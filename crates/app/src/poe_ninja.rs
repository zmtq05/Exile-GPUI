//! poe.ninja에서 리그 목록과 시세를 받고 디스크 캐시를 읽고 쓴다. 룬 닌자와 창고 시세가 함께 쓴다.

use exile_core::{
    game::Game,
    rune_ninja::{NinjaLeague, parse_index_state_leagues},
    stash_ninja::{GroupId, PriceCache, PriceGroup, mirror::MarketMirror, view::collect_group},
    state::store::save_atomic,
};
use futures::{AsyncReadExt, executor::block_on};
use http_client::{AsyncBody, HttpClient, HttpRequestExt, Request};
use reqwest_client::ReqwestClient;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

const TIMEOUT: Duration = Duration::from_secs(10);
const PRICES: &str = "poe_ninja.json";
const MIRROR_BASE: &str = "https://raw.githubusercontent.com/zmtq05/Exile-GPUI/market-data/dist";

fn mirror_url(game: Game) -> String {
    format!("{MIRROR_BASE}/{}.json", game.token())
}

fn fetch_mirror(game: Game) -> Result<(MarketMirror, u64), String> {
    let _runtime = reqwest_client::runtime().enter();
    let body = block_on(get(&client()?, &mirror_url(game)))?;
    let now = unix();
    Ok((MarketMirror::parse(body.as_bytes(), game, now)?, now))
}

pub(crate) fn unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn client() -> Result<ReqwestClient, String> {
    let agent = exile_core::http_identity::user_agent(env!("CARGO_PKG_VERSION"))
        .map_err(|e| e.to_string())?;
    ReqwestClient::proxy_user_agent_and_read_timeout(None, &agent, Some(TIMEOUT))
        .map_err(|e| e.to_string())
}

async fn get(client: &ReqwestClient, url: &str) -> Result<String, String> {
    let request = Request::get(url)
        .timeout(TIMEOUT)
        .body(AsyncBody::empty())
        .map_err(|e| e.to_string())?;
    let response = client.send(request).await.map_err(|e| e.to_string())?;
    if !response.status().is_success() {
        return Err(response.status().to_string());
    }
    let mut body = String::new();
    response
        .into_body()
        .take(16 * 1024 * 1024)
        .read_to_string(&mut body)
        .await
        .map_err(|e| e.to_string())?;
    Ok(body)
}

pub(crate) struct LeagueList {
    pub leagues: Vec<NinjaLeague>,
    /// 미러는 시즌 전환 전 목록일 수 있어 자동 리그를 확정하지 않는다.
    pub confirmed: bool,
}

pub(crate) fn fetch_leagues(game: Game) -> Result<LeagueList, String> {
    primary_leagues(game).or_else(|primary_err| {
        if let Ok((mirror, _)) = fetch_mirror(game)
            && let Ok(leagues) = mirror.leagues()
            && !leagues.is_empty()
        {
            log::info!("{} 리그 목록을 미러에서 복구: {primary_err}", game.token());
            return Ok(LeagueList {
                leagues,
                confirmed: false,
            });
        }
        Err(primary_err)
    })
}

fn primary_leagues(game: Game) -> Result<LeagueList, String> {
    let _runtime = reqwest_client::runtime().enter();
    let client = client()?;
    let url = format!("https://poe.ninja/{}/api/data/index-state", game.token());
    let body = block_on(get(&client, &url))?;
    let leagues = parse_index_state_leagues(&body).map_err(|e| e.to_string())?;
    if leagues.is_empty() {
        return Err("빈 리그 목록".into());
    }
    Ok(LeagueList {
        leagues,
        confirmed: true,
    })
}

/// 묶음마다의 시세. 여러 묶음이 함께 쓰는 종류는 한 번만 받는다.
pub(crate) fn fetch_groups(game: Game, groups: &[GroupId], league: &str) -> Vec<GroupResult> {
    let kinds: BTreeSet<_> = groups
        .iter()
        .flat_map(|group| group.fetch_types(game))
        .copied()
        .collect();
    let responses = fetch_kinds(game, kinds, league);
    let fetched_unix_secs = unix();
    let results = groups
        .iter()
        .map(|group| match &responses {
            Ok(responses) => collect_group(game, *group, responses).map(|prices| PriceGroup {
                league: league.into(),
                fetched_unix_secs,
                retry_unix_secs: None,
                prices,
            }),
            Err(e) => Err(e.clone()),
        })
        .collect();
    resolve_groups(game, groups, league, results, || fetch_mirror(game))
}

pub(crate) type GroupResult = Result<PriceGroup, String>;

fn resolve_groups(
    game: Game,
    groups: &[GroupId],
    league: &str,
    mut results: Vec<GroupResult>,
    load: impl FnOnce() -> Result<(MarketMirror, u64), String>,
) -> Vec<GroupResult> {
    if results.iter().all(Result::is_ok) {
        return results;
    }
    if let Ok((mirror, now)) = load() {
        for (&group, result) in groups.iter().zip(&mut results) {
            if let Err(primary_err) = result
                && let Ok(prices) = mirror.collect_price_group(game, group, league, now)
            {
                log::info!(
                    "{} {group} 시세를 미러에서 복구: {primary_err}",
                    game.token()
                );
                *result = Ok(prices);
            }
        }
    }
    results
}

fn fetch_kinds(
    game: Game,
    kinds: BTreeSet<&'static str>,
    league: &str,
) -> Result<BTreeMap<&'static str, Result<String, String>>, String> {
    let _runtime = reqwest_client::runtime().enter();
    let client = client()?;
    // 상류 `Stash_PriceFetch` 440~441행: 두 게임 모두 거래소 개요를 쓴다.
    let base = format!(
        "https://poe.ninja/{}/api/economy/exchange/current/overview",
        game.token()
    );
    let requests = kinds.into_iter().map(|kind| {
        let (client, base) = (&client, &base);
        async move {
            let response =
                match url::Url::parse_with_params(base, &[("league", league), ("type", kind)]) {
                    Ok(url) => get(client, url.as_str()).await,
                    Err(e) => Err(e.to_string()),
                };
            (kind, response)
        }
    });
    Ok(block_on(futures::future::join_all(requests))
        .into_iter()
        .collect())
}

/// 상태 폴더가 게임별이라 파일도 게임마다 따로다. 읽지 못하면 새로 받는다.
pub(crate) fn load_cache(dir: &Path, game: Game) -> PriceCache {
    std::fs::read(dir.join(PRICES))
        .ok()
        .and_then(|bytes| PriceCache::from_json(&bytes, game).ok())
        .unwrap_or_default()
}

pub(crate) fn save_cache(dir: &Path, cache: &PriceCache) {
    if let Err(e) = save_atomic(&dir.join(PRICES), cache) {
        log::warn!("poe.ninja 시세 저장: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use exile_core::stash_ninja::mirror::{MIRROR_FORMAT_VERSION, MirrorEntry};

    #[test]
    fn primary_success_skips_mirror() {
        let results = resolve_groups(
            Game::Poe2,
            &[GroupId::Currency],
            "Test",
            vec![Ok(PriceGroup::default())],
            || panic!("unexpected mirror request"),
        );
        assert!(results[0].is_ok());
    }

    #[test]
    fn only_failed_groups_use_mirror() {
        let entry = MirrorEntry {
            fetched_at: 100,
            body: r#"{"core":{"primary":"chaos"},"lines":[{"id":"rune","primaryValue":2}]}"#.into(),
        };
        let entries = BTreeMap::from([("Runes".into(), entry.clone()), ("Currency".into(), entry)]);
        let mirror = MarketMirror {
            format_version: MIRROR_FORMAT_VERSION,
            game: "poe2".into(),
            generated_at: 100,
            index_fetched_at: None,
            index_state: None,
            leagues: BTreeMap::from([("Test".into(), entries)]),
        };
        let results = resolve_groups(
            Game::Poe2,
            &[GroupId::Runes, GroupId::Currency, GroupId::Idols],
            "Test",
            vec![
                Err("timeout".into()),
                Ok(PriceGroup::default()),
                Err("503".into()),
            ],
            || Ok((mirror, 200)),
        );
        assert_eq!(results[0].as_ref().unwrap().prices["rune"].units[0], 2.);
        assert_eq!(results[0].as_ref().unwrap().fetched_unix_secs, 100);
        assert!(results[1].as_ref().unwrap().prices.is_empty());
        assert_eq!(results[2].as_ref().unwrap_err(), "503");
    }

    #[test]
    fn unavailable_mirror_preserves_primary_error() {
        let results = resolve_groups(
            Game::Poe2,
            &[GroupId::Runes],
            "Test",
            vec![Err("timeout".into())],
            || Err("404".into()),
        );
        assert_eq!(results[0].as_ref().unwrap_err(), "timeout");
    }
}
