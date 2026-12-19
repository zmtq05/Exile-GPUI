//! 창고 시세(Exile-UI `modules/stash-ninja.ahk`) 앱 쪽: 시세 받기, 디스크 캐시, 열린 탭의 그림 자료.

use crate::rune_ninja::economy;
use exile_core::{
    game::Game,
    geometry::PhysicalPoint,
    stash_ninja::{config::Config, view::collect_group, *},
    state::store::save_atomic,
};
use std::{collections::BTreeMap, path::Path, sync::LazyLock};

pub(crate) use exile_core::stash_ninja::view::{Frame, OpenTab};

const PRICES: &str = "stash_ninja_prices.json";
/// 상류 `stash-ninja.ini`의 탭별 값과 공통 프로필.
const CONFIG: &str = "stash_ninja.json";

/// 훅이 숫자키를 돌려줄 때 쓰는 고정 번호. 배치 자료·치트시트 번호와 겹치지 않는다.
pub(crate) const DIGITS: u64 = (u64::MAX >> 4) - 2;

/// 게임의 내장 배치 자료. 한 번만 푼다.
pub(crate) fn layout(game: Game) -> &'static Layout {
    static POE1: LazyLock<Layout> = LazyLock::new(Layout::poe1);
    static POE2: LazyLock<Layout> = LazyLock::new(Layout::poe2);
    match game {
        Game::Poe1 => &POE1,
        Game::Poe2 => &POE2,
    }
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

/// 상태 폴더가 게임별이라 파일도 게임마다 따로다. 파일이 없으면 그 게임의 기본값이다. 해석하지 못한 파일은 `stash_ninja.json.bad`로 옮기고 기본값을 쓴다.
/// 읽거나 옮기지 못하면 `Err`이고, 원본을 덮지 않게 부르는 쪽이 고치기를 막는다.
pub(crate) fn load_config(dir: &Path, game: Game) -> Result<Config, String> {
    let path = dir.join(CONFIG);
    let bytes = match std::fs::read(&path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Config::new(game)),
        Err(e) => return Err(format!("{CONFIG}을 읽지 못했습니다: {e}")),
    };
    match Config::from_json(&bytes, game) {
        Ok(config) => Ok(config),
        Err(parse) => {
            let bad = path.with_extension("json.bad");
            std::fs::rename(&path, &bad).map_err(|e| {
                format!("{CONFIG}을 해석하지 못했고({parse}) 옆으로 옮기지도 못했습니다: {e}")
            })?;
            log::warn!("창고 시세 설정 해석: {parse}. stash_ninja.json.bad로 옮김");
            Ok(Config::new(game))
        }
    }
}

pub(crate) fn save_config(dir: &Path, config: &Config) {
    if let Err(e) = save_atomic(&dir.join(CONFIG), config) {
        log::warn!("창고 시세 설정 저장: {e}");
    }
}

/// 리그 설정이 비었으면 poe.ninja의 첫 경제 리그를 쓴다. 목록을 받지 못하면 Standard.
/// 활성 리그를 poe.ninja 목록에서 찾는다. 못 찾으면 `None`이고 부르는 쪽이 Standard로 대신한다.
pub(crate) fn active_league(game: Game, agent: &str) -> Option<String> {
    match economy::fetch_leagues(game, agent) {
        Ok(leagues) => leagues.into_iter().next().map(|l| l.name),
        Err(e) => {
            log::warn!("poe.ninja 리그 목록: {e}");
            None
        }
    }
}

/// 묶음 하나의 시세를 받는다. 돌려준 리그로 캐시에 적는다.
pub(crate) fn fetch_group(
    game: Game,
    group: &str,
    league: &str,
    agent: &str,
) -> Result<BTreeMap<String, Price>, String> {
    // 상류 `Stash_PriceFetch` 440~441행: 두 게임 모두 거래소 개요를 쓴다.
    let base = format!(
        "https://poe.ninja/{}/api/economy/exchange/current/overview",
        game.token()
    );
    let urls = fetch_types(game, group)
        .iter()
        .map(|kind| {
            url::Url::parse_with_params(&base, &[("league", league), ("type", *kind)])
                .map(|u| (*kind, u.to_string()))
                .map_err(|e| e.to_string())
        })
        .collect::<Result<Vec<_>, _>>()?;
    if urls.is_empty() {
        return Err(format!("시세 종류가 없는 묶음: {group}"));
    }
    collect_group(game, economy::get_all(&urls, agent)?)
}

/// 옴니키를 누른 칸이 든 탭(내장 배치 자료).
pub(crate) fn pick_tab(
    game: Game,
    name: &str,
    cursor: Option<PhysicalPoint>,
    height: i32,
    controller: bool,
    config: &Config,
    dedicated: impl Fn(&str) -> bool,
) -> Option<usize> {
    view::pick_tab(
        layout(game),
        name,
        cursor,
        height,
        controller,
        config,
        dedicated,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partial_poe1_config_uses_poe1_profiles() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join(CONFIG),
            r#"{"use_global":true,"tabs":{"currency":{"gap":4}}}"#,
        )
        .unwrap();
        let config = load_config(dir.path(), Game::Poe1).unwrap();
        assert!(config.use_global);
        assert_eq!(config.global, default_profiles(Game::Poe1));
        assert_eq!(config.tabs["currency"].gap, Some(4));
        assert_eq!(
            config.tabs["currency"].profiles,
            default_profiles(Game::Poe1)
        );
    }

    #[test]
    fn config_round_trips_and_moves_a_broken_file_aside() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            load_config(dir.path(), Game::Poe2),
            Ok(Config::new(Game::Poe2))
        );

        let config = Config {
            use_global: true,
            ..Config::new(Game::Poe1)
        };
        save_config(dir.path(), &config);
        assert_eq!(load_config(dir.path(), Game::Poe1), Ok(config));

        std::fs::write(dir.path().join(CONFIG), "{").unwrap();
        assert_eq!(
            load_config(dir.path(), Game::Poe1),
            Ok(Config::new(Game::Poe1))
        );
        assert!(
            !dir.path().join(CONFIG).exists(),
            "다음 저장이 덮지 않게 옮긴다"
        );
        assert_eq!(
            std::fs::read_to_string(dir.path().join("stash_ninja.json.bad")).unwrap(),
            "{"
        );
    }

    #[test]
    fn unreadable_config_is_an_error_and_stays_in_place() {
        let dir = tempfile::tempdir().unwrap();
        // 폴더는 파일로 읽을 수 없다. 읽기 실패를 흉내 낸다.
        std::fs::create_dir(dir.path().join(CONFIG)).unwrap();
        assert!(load_config(dir.path(), Game::Poe2).is_err());
        assert!(dir.path().join(CONFIG).is_dir(), "원본을 건드리지 않는다");
    }
}
