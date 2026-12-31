//! poe.ninja에서 리그 목록과 시세를 받고 디스크 캐시를 읽고 쓴다. 룬 닌자와 창고 시세가 함께 쓴다.

use exile_core::{
    game::Game,
    rune_ninja::{NinjaLeague, parse_index_state_leagues},
    stash_ninja::{GroupId, PriceCache, PriceGroup, mirror::MarketMirror, view::collect_group},
    state::store::save_atomic,
};
use futures::executor::block_on;
use http_client::{AsyncBody, HttpClient, HttpRequestExt, Request};
use reqwest_client::ReqwestClient;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

const TIMEOUT: Duration = Duration::from_secs(10);
const BODY_LIMIT: usize = 16 * 1024 * 1024;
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
    read_body(response.into_body()).await
}

async fn read_body(body: AsyncBody) -> Result<String, String> {
    let bytes = crate::http_body::read_limited(body, BODY_LIMIT)
        .await
        .map_err(|e| e.to_string())?
        .ok_or("poe.ninja 응답 크기가 제한을 넘었습니다")?;
    String::from_utf8(bytes).map_err(|_| "stream did not contain valid UTF-8".into())
}

pub(crate) struct LeagueList {
    pub leagues: Vec<NinjaLeague>,
    /// 미러는 시즌 전환 전 목록일 수 있어 자동 리그를 확정하지 않는다.
    pub confirmed: bool,
}

pub(crate) fn fetch_leagues(
    game: Game,
    mirror: &mut Option<Result<(MarketMirror, u64), String>>,
) -> Result<LeagueList, String> {
    primary_leagues(game).or_else(|primary_err| {
        if let Ok((mirror, _)) = mirror.get_or_insert_with(|| fetch_mirror(game))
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
pub(crate) fn fetch_groups(
    game: Game,
    groups: Vec<(GroupId, Arc<str>)>,
    league: &str,
    cached: &[GroupId],
    mirror: Option<Result<(MarketMirror, u64), String>>,
    mut send: impl FnMut(Vec<(GroupId, Arc<str>)>, Vec<GroupResult>),
) {
    if cached.len() == groups.len() {
        let results = vec![Ok(None); groups.len()];
        return send(groups, results);
    }
    let kinds = groups
        .iter()
        .filter(|(group, _)| !cached.contains(group))
        .flat_map(|(group, _)| group.fetch_types(game))
        .copied()
        .collect();
    let responses = fetch_kinds(game, kinds, league);
    let fetched_unix_secs = unix();
    let results = groups
        .iter()
        .map(|(group, _)| {
            if cached.contains(group) {
                return Ok(None);
            }
            let responses = responses.as_ref().map_err(Clone::clone)?;
            let prices = collect_group(game, *group, responses)?;
            Ok(Some(PriceGroup {
                league: league.into(),
                fetched_unix_secs,
                prices,
                ..Default::default()
            }))
        })
        .collect();
    resolve_groups(
        game,
        groups,
        league,
        results,
        mirror,
        || fetch_mirror(game),
        send,
    );
}

/// `Ok(None)`이면 리그만 확인했다. 캐시의 시세 시각과 재시도 시각을 그대로 쓴다.
pub(crate) type GroupResult = Result<Option<PriceGroup>, String>;

fn resolve_groups(
    game: Game,
    mut groups: Vec<(GroupId, Arc<str>)>,
    league: &str,
    mut results: Vec<GroupResult>,
    mirror: Option<Result<(MarketMirror, u64), String>>,
    load: impl FnOnce() -> Result<(MarketMirror, u64), String>,
    mut send: impl FnMut(Vec<(GroupId, Arc<str>)>, Vec<GroupResult>),
) {
    if results.iter().all(Result::is_ok) {
        return send(groups, results);
    }
    // 리그 확인 때 미러까지 시도했다면 성공·실패 모두 그대로 쓴다.
    // 새로 받아야 할 때만 원본에서 끝난 묶음을 먼저 보낸다.
    if mirror.is_none() && results.iter().any(Result::is_ok) {
        let mut ready = Vec::new();
        let mut prices = Vec::new();
        let mut pending = Vec::new();
        let mut errors = Vec::new();
        for (request, result) in groups.into_iter().zip(results) {
            if result.is_ok() {
                ready.push(request);
                prices.push(result);
            } else {
                pending.push(request);
                errors.push(result);
            }
        }
        send(ready, prices);
        groups = pending;
        results = errors;
    }
    if let Ok((mirror, now)) = mirror.unwrap_or_else(load) {
        for (&(group, _), result) in groups.iter().zip(&mut results) {
            if let Err(primary_err) = result
                && let Ok(prices) = mirror.collect_price_group(game, group, league, now)
            {
                log::info!(
                    "{} {group} 시세를 미러에서 복구: {primary_err}",
                    game.token()
                );
                *result = Ok(Some(prices));
            }
        }
    }
    send(groups, results);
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
    fn accepts_json_at_the_limit_and_rejects_a_trailing_byte() {
        let mut json = b"{}".to_vec();
        json.resize(BODY_LIMIT, b' ');
        let body = block_on(read_body(json.into())).unwrap();
        assert_eq!(body.len(), BODY_LIMIT);
        let mut oversized = body.into_bytes();
        oversized.push(b'!');
        assert!(block_on(read_body(oversized.into())).is_err());
    }

    #[test]
    fn rejects_invalid_utf8() {
        assert!(block_on(read_body(vec![0xff].into())).is_err());
    }

    #[test]
    fn primary_success_skips_mirror() {
        let group = GroupId::Currency;
        let prices = PriceGroup {
            league: "Test".into(),
            fetched_unix_secs: 123,
            ..Default::default()
        };
        let mut delivered = Vec::new();
        resolve_groups(
            Game::Poe2,
            vec![(group, Arc::from("Test"))],
            "Test",
            vec![Ok(Some(prices.clone()))],
            None,
            || panic!("unexpected mirror request"),
            |_, results| delivered.extend(results),
        );
        assert_eq!(delivered, [Ok(Some(prices))]);
    }

    #[test]
    fn primary_prices_arrive_before_the_mirror_with_the_original_requests() {
        let runes = Arc::<str>::from("");
        let currency = Arc::<str>::from("");
        let prices = PriceGroup {
            league: "Test".into(),
            fetched_unix_secs: 123,
            ..Default::default()
        };
        let mirror_started = std::cell::Cell::new(false);
        let mut replies = Vec::new();
        resolve_groups(
            Game::Poe2,
            vec![
                (GroupId::Runes, Arc::clone(&runes)),
                (GroupId::Currency, Arc::clone(&currency)),
            ],
            "Test",
            vec![Err("timeout".into()), Ok(Some(prices.clone()))],
            None,
            || {
                mirror_started.set(true);
                Err("404".into())
            },
            |requests, results| replies.push((mirror_started.get(), requests, results)),
        );
        assert_eq!(replies.len(), 2);
        let (started, requests, results) = &replies[0];
        assert!(!*started);
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].0, GroupId::Currency);
        assert!(Arc::ptr_eq(&requests[0].1, &currency));
        assert_eq!(results, &[Ok(Some(prices))]);
        let (started, requests, results) = &replies[1];
        assert!(*started);
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].0, GroupId::Runes);
        assert!(Arc::ptr_eq(&requests[0].1, &runes));
        assert_eq!(results, &[Err("timeout".into())]);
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
        let mut delivered = Vec::new();
        resolve_groups(
            Game::Poe2,
            [
                GroupId::Runes,
                GroupId::Currency,
                GroupId::Idols,
                GroupId::Abyss,
            ]
            .map(|group| (group, Arc::from("Test")))
            .into(),
            "Test",
            vec![
                Err("timeout".into()),
                Ok(Some(PriceGroup::default())),
                Err("503".into()),
                Ok(None),
            ],
            Some(Ok((mirror, 200))),
            || panic!("리그 확인 때 받은 미러를 다시 요청함"),
            |_, results| delivered.extend(results),
        );
        let recovered = delivered[0].as_ref().unwrap().as_ref().unwrap();
        assert_eq!(recovered.prices["rune"].units[0], Some(2.));
        assert_eq!(recovered.fetched_unix_secs, 100);
        assert_eq!(delivered[1], Ok(Some(PriceGroup::default())));
        assert_eq!(delivered[2].as_ref().unwrap_err(), "503");
        assert_eq!(delivered[3], Ok(None));
    }

    #[test]
    fn unavailable_mirror_preserves_primary_error() {
        let mut delivered = Vec::new();
        resolve_groups(
            Game::Poe2,
            vec![(GroupId::Runes, Arc::from("Test"))],
            "Test",
            vec![Err("timeout".into())],
            Some(Err("404".into())),
            || panic!("이미 실패한 미러를 다시 요청함"),
            |_, results| delivered.extend(results),
        );
        assert_eq!(delivered, [Err("timeout".into())]);
    }
}
