use exile_core::{game::Game, rune_ninja::*, state::store::save_atomic};
use futures::{AsyncReadExt, executor::block_on};
use http_client::{AsyncBody, HttpClient, HttpRequestExt, Request};
use reqwest_client::ReqwestClient;
use std::{
    path::Path,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
const TIMEOUT: Duration = Duration::from_secs(10);
const PRICES: &str = "poe_ninja_prices.json";
const LEAGUES: &str = "poe_ninja_leagues.json";
pub(crate) fn unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
fn client(agent: &str) -> Result<ReqwestClient, String> {
    ReqwestClient::proxy_user_agent_and_read_timeout(None, agent, Some(TIMEOUT))
        .map_err(|e| e.to_string())
}
async fn get_async(client: &ReqwestClient, url: &str) -> Result<String, String> {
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
/// poe.ninja의 그 게임 경제 리그 목록.
pub fn fetch_leagues(game: Game, user_agent: &str) -> Result<Vec<NinjaLeague>, String> {
    let _runtime = reqwest_client::runtime().enter();
    let client = client(user_agent)?;
    let url = format!("https://poe.ninja/{}/api/data/index-state", game.token());
    let body = block_on(get_async(&client, &url))?;
    parse_index_state_leagues(&body).map_err(|e| e.to_string())
}
pub fn fetch_prices(league: &str, user_agent: &str) -> Result<PriceSnapshot, String> {
    let urls = POE2_EXCHANGE_CATEGORIES
        .iter()
        .map(|cat| {
            url::Url::parse_with_params(
                "https://poe.ninja/poe2/api/economy/exchange/current/overview",
                &[("league", league), ("type", *cat)],
            )
            .map(|u| (*cat, u.to_string()))
            .map_err(|e| e.to_string())
        })
        .collect::<Result<Vec<_>, _>>()?;
    collect_prices(league, get_all(&urls, user_agent)?)
}

/// 주소들을 한꺼번에 받아 이름표와 함께 돌려준다.
pub(crate) fn get_all<'a>(
    urls: &[(&'a str, String)],
    user_agent: &str,
) -> Result<Vec<Fetched<'a>>, String> {
    let _runtime = reqwest_client::runtime().enter();
    let client = client(user_agent)?;
    Ok(block_on(futures::future::join_all(urls.iter().map(
        |(name, url)| {
            let client = &client;
            async move { (*name, get_async(client, url).await) }
        },
    ))))
}
#[test]
fn empty_categories_fail() {
    let empty = r#"{"core":{"primary":"exalted","rates":{}},"items":[{"id":"exalted","name":"Exalted Orb"}],"lines":[]}"#;
    assert!(
        collect_prices(
            "A",
            vec![
                ("Rune", Ok(empty.into())),
                ("Currency", Err("offline".into()))
            ]
        )
        .is_err()
    );
}
fn collect_prices(
    league: &str,
    responses: Vec<(&str, Result<String, String>)>,
) -> Result<PriceSnapshot, String> {
    let mut items = std::collections::BTreeMap::new();
    for (cat, response) in responses {
        match response.and_then(|s| parse_exchange_overview(&s).map_err(|e| e.to_string())) {
            Ok(rows) if !rows.is_empty() => items.extend(rows),
            Ok(_) => log::warn!("poe.ninja {cat}: 빈 응답"),
            Err(e) => log::warn!("poe.ninja {cat}: {e}"),
        }
    }
    if items.is_empty() {
        return Err("poe.ninja 시세를 가져오지 못했습니다".into());
    }
    Ok(PriceSnapshot {
        league: league.into(),
        items,
        fetched_unix_secs: unix(),
    })
}
#[derive(Default, Clone)]
pub(crate) struct EconomyCache {
    pub snapshot: Option<PriceSnapshot>,
    pub leagues: Vec<NinjaLeague>,
    pub in_flight: bool,
    last_failed_at: Option<Instant>,
    active: String,
}
impl EconomyCache {
    pub fn league(&self, setting: &str) -> String {
        if !setting.trim().is_empty() {
            setting.trim().into()
        } else {
            self.leagues
                .first()
                .map(|l| l.name.clone())
                .unwrap_or_else(|| "Standard".into())
        }
    }
    pub fn set_leagues(&mut self, leagues: Vec<NinjaLeague>, setting: &str) -> bool {
        self.leagues = leagues;
        self.active = self.league(setting);
        self.snapshot.take_if(|s| s.league != self.active).is_some()
    }
    pub fn begin(&mut self, setting: &str, time: u64, now: Instant) -> bool {
        let league = self.league(setting);
        if self.active != league {
            self.active = league;
            self.last_failed_at = None;
            self.in_flight = false;
            if self
                .snapshot
                .as_ref()
                .is_some_and(|s| s.league != self.active)
            {
                self.snapshot = None;
            }
        }
        if self.in_flight
            || self
                .last_failed_at
                .is_some_and(|t| now.duration_since(t) < Duration::from_secs(600))
            || self.snapshot.as_ref().is_some_and(|s| {
                time.checked_sub(s.fetched_unix_secs)
                    .is_some_and(|age| age < 3600)
            })
        {
            return false;
        }
        self.in_flight = true;
        true
    }
    pub fn failed(&mut self, now: Instant) {
        self.in_flight = false;
        self.last_failed_at = Some(now);
    }
    pub fn load(dir: &Path) -> Self {
        let snapshot = std::fs::read(dir.join(PRICES))
            .ok()
            .and_then(|bytes| serde_json::from_slice::<PriceSnapshot>(&bytes).ok())
            .filter(|s| !s.items.is_empty());
        let leagues = std::fs::read_to_string(dir.join(LEAGUES))
            .ok()
            .and_then(|s| parse_index_state_leagues(&s).ok())
            .unwrap_or_default();
        Self {
            snapshot,
            leagues,
            ..Self::default()
        }
    }
    pub fn save(&self, dir: &Path) {
        if let Some(prices) = &self.snapshot
            && let Err(e) = save_atomic(&dir.join(PRICES), prices)
        {
            log::warn!("poe.ninja prices: {e}")
        }
        if !self.leagues.is_empty() {
            let leagues = self
                .leagues
                .iter()
                .map(|l| serde_json::json!({"name":l.name,"displayName":l.display_name}))
                .collect::<Vec<_>>();
            if let Err(e) = save_atomic(
                &dir.join(LEAGUES),
                &serde_json::json!({"economyLeagues":leagues}),
            ) {
                log::warn!("poe.ninja leagues: {e}")
            }
        }
    }
}

/// 주소 이름과 응답 본문 또는 오류.
pub(crate) type Fetched<'a> = (&'a str, Result<String, String>);
